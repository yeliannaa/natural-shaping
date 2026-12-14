"""Local handoff for a confirmed High-P composition. No generation or adoption."""
import json
import re
import tempfile
from pathlib import Path

from PIL import Image

from .edge_return import save_new_png
from .errors import WorkflowError
from .images import _inward_feather, match_profile, number
from .photo_workflow import _comparisons, _manifest_digest
from .pixel_review import checked_file, checked_image, checked_mask, difference_report
from .storage import _is_link_or_reparse, file_digest, publish_verified_copy, write_immutable_atomic


def _folder(value, new=False):
    if not isinstance(value, (str, Path)) or not Path(value).is_absolute():
        raise WorkflowError("invalid_destination", "请选择绝对路径。")
    path = Path(value)
    if ".." in path.parts or any(_is_link_or_reparse(p) for p in (path, *path.parents)):
        raise WorkflowError("invalid_destination", "任务路径不能跨越链接。")
    if new:
        if not path.parent.is_dir() or path.exists():
            raise WorkflowError("destination_exists", "请在已有目录下使用新的任务名。")
    elif not path.is_dir():
        raise WorkflowError("not_found", "未找到高 P 任务。")
    return path


def _read_json(path):
    path, sha = checked_file(path)
    if path.stat().st_size > 128*1024:
        raise WorkflowError("invalid_argument", "方案文件超过 128 KiB。")
    try:
        row = json.loads(path.read_text(encoding="utf-8-sig"))
    except (ValueError, OSError) as exc:
        raise WorkflowError("invalid_argument", "无法读取修图方案。") from exc
    checked_file(path, sha)
    if not isinstance(row, dict):
        raise WorkflowError("invalid_argument", "修图方案应为 JSON 对象。")
    return row


def _write(path, row):
    write_immutable_atomic(path, json.dumps(row, ensure_ascii=False, allow_nan=False, indent=2).encode())


def _rect(rect, frame, label):
    if (not isinstance(rect, list) or len(rect) != 4 or any(type(k) is not int for k in rect)
            or not (frame[0] <= rect[0] < rect[2] <= frame[2] and frame[1] <= rect[1] < rect[3] <= frame[3])):
        raise WorkflowError("invalid_rectangle", f"{label}须为画幅内的原图像素边界 [左,上,右,下]。")
    return [v-frame[k % 2] for k, v in enumerate(rect)]


def _opaque(image):
    if image.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("invalid_argument", "整图高 P 需使用不透明照片。")


def _validate_plan(plan):
    texts = {"version", "choice", "confirmation", "design"}
    fields = texts | {"source_sha256", "sketch_sha256", "style", "crop_xyxy", "protect_xyxy", "review_xyxy"}
    if (set(plan) != fields or plan["style"] != "highp"
            or any(not isinstance(plan[k], str) or not plan[k].strip() or len(plan[k]) > 8192 for k in texts)
            or any(not isinstance(plan[k], str) or not re.fullmatch(r"[a-f0-9]{64}", plan[k])
                   for k in ("source_sha256", "sketch_sha256"))
            or not isinstance(plan["protect_xyxy"], list) or len(plan["protect_xyxy"]) > 64):
        raise WorkflowError("invalid_plan", "须记录原片、草图、选项、确认依据、高 P 设计、裁框及保护范围。")


def highp_prepare(source, sketch, plan, job):
    """The operator checks the actual message evidence. The core binds the selected files."""
    root = _folder(job, new=True)
    if not isinstance(plan, dict):
        plan = _read_json(plan)
    _validate_plan(plan)
    source_image, _ = checked_image(source, plan["source_sha256"])
    _opaque(source_image)
    checked_image(sketch, plan["sketch_sha256"])
    crop = _rect(plan["crop_xyxy"], [0, 0, *source_image.size], "取景")
    if min(crop[2]-crop[0], crop[3]-crop[1]) < 4:
        raise WorkflowError("invalid_rectangle", "裁框太小。")
    protected = [_rect(box, crop, "硬保护") for box in plan["protect_xyxy"]]
    review = _rect(plan["review_xyxy"], crop, "复核区域")
    before = source_image.crop(crop)
    prompt = (f"Retouch this exact {before.width} x {before.height} cosplay photograph. "
              "Keep all four edges and the aspect ratio. Preserve identity, contact points and occlusion. "
              "Keep geometry and texture within the following protected areas stable "
              f"(left, top, right, bottom in input pixels): {protected}.\n" + plan["design"])
    root.mkdir()
    path = root / "before.png"
    save_new_png(before, path)
    row = dict(schema=1, plan=plan, original_size=list(source_image.size), dimensions=list(before.size),
               before_sha256=file_digest(path), review=review, protected=protected, prompt=prompt)
    _write(root / "highp.json", row)
    return {"stage": "highp_prepared", "job": str(root), "input": str(path), "prompt": prompt,
            "dimensions": row["dimensions"], "crop": crop, "plan_digest": _manifest_digest(row),
            "input_sha256": row["before_sha256"], "automatic_upload": False}


def _verified(job, plan_digest):
    root = _folder(job)
    row = _read_json(root/"highp.json")
    if _manifest_digest(row) != plan_digest:
        raise WorkflowError("stale_plan", "当前方案与生成任务不一致。")
    before, _ = checked_image(root/"before.png", row["before_sha256"])
    return root, row, before


def highp_preview(prepared, plan_digest, candidate, job, mask=None, feather=0, candidate_sha256=None):
    """Require an aligned canvas. Resample only equal-ratio whole-image candidates."""
    parent, row, before = _verified(prepared, plan_digest)
    root = _folder(job, new=True)
    image, sha = checked_image(candidate, candidate_sha256)
    _opaque(image)
    native_size = image.size
    if image.width * before.height != before.width * image.height:
        raise WorkflowError("frame_mismatch", "候选比例与选定构图不一致，请先检查裁框，不能强行拉伸。")
    image, color = match_profile(image, before)
    native_input = before.size
    review = row["review"]
    # Keep genuine high-resolution returns for whole-frame design. When a mask
    # or lock is present, exact samples from the native baseline take priority.
    keep_larger = mask is None and not row["protected"] and image.width > before.width
    if keep_larger:
        review = [round(v * image.width / before.width) for v in review]
        before = before.resize(image.size, Image.Resampling.LANCZOS)
    elif image.size != before.size:
        image = image.resize(before.size, Image.Resampling.LANCZOS)
    feather = number(feather, "feather", 0, 256)
    if mask is None:
        allowed, mask_sha = Image.new("L", before.size, 255), None
    else:
        allowed, mask_sha = checked_mask(mask, before.size)
    for box in row["protected"]:
        allowed.paste(0, tuple(box))
    if not allowed.getbbox():
        raise WorkflowError("empty_mask", "保护区域排除了全部可修改范围。")
    effective = _inward_feather(allowed, feather)
    raw = difference_report(before, image, allowed)
    result = Image.composite(image, before, effective)
    result.info = dict(before.info)
    root.mkdir()
    preview = root / "preview.png"
    save_new_png(result, preview)
    actual, output_sha = checked_image(preview)
    diff = difference_report(before, actual, allowed)
    if not diff["outside_exact"] or not diff["icc_exact"] or diff["alpha_changed"]:
        raise WorkflowError("protection_failed", "实际成片未通过保护检查。")
    checked_file(parent/"before.png", row["before_sha256"])
    comparison = {"changed_frame": False, "geometry": {"review": review}}
    if keep_larger:
        with tempfile.TemporaryDirectory(dir=root) as temp:
            save_new_png(before, Path(temp)/"before.png")
            pages, hashes, errors = _comparisons(Path(temp), comparison, preview, fit=True)
    else:
        pages, hashes, errors = _comparisons(parent, comparison, preview, fit=True)
    checked_file(parent/"before.png", row["before_sha256"])
    checked_file(preview, output_sha)
    crop = row["plan"]["crop_xyxy"]
    receipt = dict(stage="highp_preview", job=str(root), preview=str(preview), sha256=output_sha,
                   source_sha256=row["plan"]["source_sha256"], plan_digest=plan_digest,
                   candidate_sha256=sha, mask_sha256=mask_sha, feather=feather,
                   dimensions=list(before.size), input_dimensions=list(native_input), crop=crop,
                   original_size=row["original_size"], comparison_rescaled=keep_larger,
                   input_sha256=row["before_sha256"], candidate_size=list(native_size),
                   protected=row["protected"], review=review, color=color, raw=raw, final=diff,
                   comparison_sha256=hashes, comparisons=pages, comparison_errors=errors,
                   automatic_adoption=False, alignment_verified=False,
                   note=f"同裁幅 {native_input[0]} × {native_input[1]} → {before.width} × {before.height}。"
                        + (f"保护范围变化 {raw['outside']['changed']} → {diff['outside']['changed']} 像素。"
                           if diff["outside"]["pixels"] else "整幅采用候选，无像素锁定区。")
                        + "请复核对位与接缝。")
    _write(root/"highp-preview.json", receipt)
    return receipt


def highp_export(job, expected_sha256, destination):
    root = _folder(job)
    receipt = _read_json(root/"highp-preview.json")
    if receipt.get("stage") != "highp_preview" or receipt.get("sha256") != expected_sha256 or not expected_sha256:
        raise WorkflowError("stale_preview", "当前预览与已核对版本不符。")
    source, _ = checked_file(root/"preview.png", expected_sha256)
    if not isinstance(destination, (str, Path)) or Path(destination).suffix.lower() != ".png":
        raise WorkflowError("invalid_destination", "请选择新的 PNG 文件名。")
    path = Path(destination)
    _folder(path.parent)
    try:
        publish_verified_copy(source, path, expected_sha256)
    except (OSError, ValueError) as exc:
        raise WorkflowError("invalid_destination", "预览发生变化或目标文件已存在。") from exc
    return {"destination": str(path), "sha256": expected_sha256}
