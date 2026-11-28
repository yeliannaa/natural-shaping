"""Photo-aware first preview with bounded local rendering and optional Image repair."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

from PIL import Image, ImageChops, ImageCms, ImageDraw, ImageFilter

from .edge_return import save_new_png
from .errors import WorkflowError
from .images import load_image, number
from .photo_workflow import MAX_PIXELS, _box, _comparisons, _guide_rect, _prompt, _return
from .presets import BUILTINS, portable_text
from .retouch import BOUNDS, _parameters, _tone
from .storage import _is_link_or_reparse, atomic_json, file_digest, project_lock, publish_verified_copy


PREVIEW = "one_click_preview"
REFINE = "one_click_refine"
RECENT = "one_click_recent"
EXPORT = "one_click_export"
LATEST = ".one-click-latest.json"
MAX_BYTES = 96 * 1024 * 1024
TONE_LIMITS = dict(exposure=.52, shadows=.42, highlights=.38, contrast=.24, warmth=.46, tint=.22, saturation=.25)
RECT = {"type": "array", "items": {"type": "number"}}


def _object(properties):
    return {"type": "object", "properties": properties, "required": list(properties), "additionalProperties": False}


def _optional(schema):
    return {"anyOf": [schema, {"type": "null"}]}


PLAN = _object({
    "subject": {"type": "string", "enum": ["portrait", "figurine", "other"]},
    "tone": _object({name: {"type": "number"} for name in BOUNDS}),
    "crop": _optional(RECT),
    "light": _optional(_object({"box": RECT, "exposure": {"type": "number"}})),
    "repair": _optional(_object({"box": RECT, "direction": {"type": "string"}})),
    "note": {"type": "string"},
})
IMAGE_PLAN = _object({"path": _optional({"type": "string"})})


def _guidance():
    root = Path(sys.executable).parent if getattr(sys, "frozen", False) else Path(__file__).resolve().parents[1]
    return (root / "skills/photocraft-natural-shaping/references/one-click-preview.md").read_text("utf-8")


def _codex():
    override = os.environ.get("NATURAL_SHAPING_CODEX_EXECUTABLE")
    if override:
        path = Path(override)
        if path.is_absolute() and path.is_file() and (os.name != "nt" or path.suffix.lower() == ".exe"):
            return str(path)
        raise WorkflowError("one_click_codex_unavailable", "找不到指定的 Codex 可执行文件。")
    found = shutil.which("codex.exe" if os.name == "nt" else "codex")
    if found:
        return found
    if os.name == "nt":
        system = Path(os.environ.get("SystemRoot", r"C:\Windows"))
        powershell = system / "System32/WindowsPowerShell/v1.0/powershell.exe"
        query = ('[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); '
                 'Import-Module "$env:SystemRoot/System32/WindowsPowerShell/v1.0/Modules/Appx/Appx.psd1"; '
                 "Get-AppxPackage -Name OpenAI.Codex | ForEach-Object { "
                 "Join-Path $_.InstallLocation 'app/resources/codex.exe' }")
        try:
            result = subprocess.run([str(powershell), "-NoProfile", "-NonInteractive", "-Command", query],
                                    capture_output=True, encoding="utf-8", errors="replace", timeout=8,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            for candidate in result.stdout.splitlines():
                path = Path(candidate.strip())
                if path.is_absolute() and path.is_file():
                    return str(path)
        except (OSError, subprocess.TimeoutExpired):
            pass
    raise WorkflowError("one_click_codex_unavailable", "请先安装并登录 Codex，再生成预览。")


def _cancelled(cancel):
    if cancel is not None and cancel.is_set():
        raise WorkflowError("cancelled", "一键试修已取消。")


def _require_login(exe):
    try:
        result = subprocess.run([exe, "login", "status"], capture_output=True, timeout=8,
                                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise WorkflowError("one_click_codex_unavailable", "无法检查 Codex 登录状态，请打开 Codex 后重试。") from exc
    if result.returncode:
        output = (result.stdout + result.stderr).lower()
        if b"not logged in" in output:
            raise WorkflowError("one_click_login_required", "请先在 Codex 登录，再回来生成预览。")
        raise WorkflowError("one_click_codex_unavailable", "无法检查 Codex 登录状态，请打开 Codex 后重试。")


def _model(exe, work, source, schema, prompt, *, image, cancel):
    name = "image" if image else "plan"
    spec, answer, trace = (work / f"{name}-{suffix}" for suffix in ("schema.json", "answer.json", "events.jsonl"))
    spec.write_text(json.dumps(schema), encoding="utf-8")
    opts = [
        exe, "-a", "never", "exec", "--ignore-user-config", "--ephemeral", "--skip-git-repo-check",
        "--sandbox", "read-only", "--disable", "shell_tool", "--disable", "unified_exec",
        "--disable", "plugins", "--disable", "view_image",
        "--enable" if image else "--disable", "image_generation", "-c", 'web_search="disabled"',
        "--json", "--cd", str(work), "--image", str(source), "--output-schema", str(spec),
        "--output-last-message", str(answer), "-",
    ]
    _cancelled(cancel)
    try:
        with trace.open("wb") as events:
            process = subprocess.Popen(opts, stdin=subprocess.PIPE, stdout=events, stderr=subprocess.DEVNULL,
                                       cwd=work, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            try:
                process.stdin.write(prompt.encode("utf-8"))
                process.stdin.close()
                deadline = time.monotonic() + (150 if image else 75)
                while process.poll() is None:
                    _cancelled(cancel)
                    if time.monotonic() >= deadline or trace.stat().st_size > 1024 * 1024:
                        raise WorkflowError("one_click_model_timeout", "模型耗时过长，请重试。")
                    time.sleep(.10)
                _cancelled(cancel)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
        if process.returncode != 0 or not answer.is_file() or answer.stat().st_size > 16_000:
            raise WorkflowError("one_click_model_unavailable", "Codex 未能完成分析。请检查登录和网络后重试。")
        result = json.loads(answer.read_text("utf-8"))
        if not isinstance(result, dict):
            raise ValueError("Invalid model response")
        if not image:
            return result
        if trace.stat().st_size > 1024 * 1024:
            raise ValueError("Oversized Image response")
        thread = next((item.get("thread_id") for item in map(json.loads, trace.read_text("utf-8").splitlines())
                       if item.get("type") == "thread.started"), None)
        return _generated_file(result.get("path"), thread)
    except (OSError, ValueError) as exc:
        raise WorkflowError("one_click_model_unavailable", "Codex 无法返回有效的照片方案或候选。") from exc


def _generated_file(raw, thread):
    if not isinstance(raw, str) or not isinstance(thread, str) or not re.fullmatch(r"[a-f0-9-]{36}", thread):
        raise ValueError("No Image artifact was returned")
    codex = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
    output_dir = (codex / "generated_images" / thread).resolve()
    path = Path(raw)
    if (not path.is_absolute() or path.suffix.lower() != ".png" or _is_link_or_reparse(path)
            or path.resolve().parent != output_dir or not path.is_file() or path.stat().st_size > MAX_BYTES):
        raise ValueError("Image result does not belong to this task")
    return path


def _thumbnail(image, path, max_edge):
    profile = image.info.get("icc_profile")
    view = image.convert("RGB")
    if profile:
        from io import BytesIO
        try:
            view = ImageCms.profileToProfile(view, ImageCms.ImageCmsProfile(BytesIO(profile)),
                                             ImageCms.createProfile("sRGB"), outputMode="RGB")
        except (OSError, ValueError, ImageCms.PyCMSError) as exc:
            raise WorkflowError("one_click_color_profile", "无法识别原片的色彩配置。") from exc
    view.thumbnail((max_edge, max_edge), Image.Resampling.LANCZOS)
    view.save(path, "PNG")


def _in_frame(box, frame):
    return frame[0] <= box[0] < box[2] <= frame[2] and frame[1] <= box[1] < box[3] <= frame[3]


def _bounded_area(value, size, frame, label, fraction):
    if value is None:
        return None
    try:
        box = _box(value, size, label)
    except WorkflowError:
        return None
    area = (box[2] - box[0]) * (box[3] - box[1])
    if _in_frame(box, frame) and area <= size[0] * size[1] * fraction:
        return [edge - frame[i % 2] for i, edge in enumerate(box)]
    return None


def _normalise(plan, size):
    subject = plan.get("subject")
    if subject not in ("portrait", "figurine", "other"):
        raise WorkflowError("one_click_plan_invalid", "照片类型无法判定，请重试。")
    suggested = plan.get("tone")
    if not isinstance(suggested, dict) or set(suggested) != set(TONE_LIMITS):
        raise WorkflowError("one_click_plan_invalid", "光色方案不完整，请重试。")
    tone = {key: max(-limit, min(number(suggested[key], key, -1_000_000, 1_000_000), limit))
            for key, limit in TONE_LIMITS.items()}
    w, h = size
    frame = [0, 0, w, h]
    if plan.get("crop") is not None:
        try:
            proposed = _box(plan["crop"], size, "取景")
            if _in_frame(proposed, frame) and all(value <= .07 * side for value, side in
                zip((proposed[0], proposed[1], w - proposed[2], h - proposed[3]), (w, h, w, h))):
                frame = list(proposed)
        except WorkflowError:
            pass
    light = plan.get("light")
    light_box = _bounded_area(light.get("box"), size, frame, "局部光线", .25) if isinstance(light, dict) else None
    exposure = number(light.get("exposure", 0), "局部曝光", -1_000_000, 1_000_000) if light_box else 0
    repair = plan.get("repair") if subject == "portrait" else None
    repair_box = _bounded_area(repair.get("box"), size, frame, "局部修复", .025) if isinstance(repair, dict) else None
    direction = repair.get("direction") if repair_box else None
    if not isinstance(direction, str) or not direction.strip():
        repair_box = None
        direction = None
    if direction:
        direction = portable_text(direction[:360]).strip()
    return subject, tone, frame, light_box, max(-.46, min(.46, exposure)), repair_box, direction


def _local_light(image, box, exposure):
    patch = image.crop(box)
    matte = Image.new("L", patch.size)
    w, h = patch.size
    inset = max(1, round(min(w, h) * .12))
    ImageDraw.Draw(matte).ellipse((inset, inset, w - inset - 1, h - inset - 1), fill=255)
    matte = matte.filter(ImageFilter.GaussianBlur(inset * .62))
    image.paste(Image.composite(_tone(patch, _parameters({"exposure": exposure})), patch, matte), box[:2])


def _image_repair(exe, work, image, target, direction, cancel):
    natural = _guide_rect([target], image.size)
    w, h = image.size
    side = min(w, h, max(160, natural[2] - natural[0], natural[3] - natural[1]))
    x = min(w - side, max(0, (target[0] + target[2] - side) // 2))
    y = min(h - side, max(0, (target[1] + target[3] - side) // 2))
    context = [x, y, x + side, y + side]
    if not _in_frame(target, context):
        raise WorkflowError("one_click_context", "局部修复范围与可配准裁片不匹配。")
    save_new_png(image.crop(context), work / "model-guide.png")
    _thumbnail(image.crop(context), work / "image-input.png", 1024)
    recipe = BUILTINS[0]["recipe"]
    prompt = _prompt(recipe, [target], context, [], direction)
    generated = _model(exe, work, work / "image-input.png", IMAGE_PLAN,
                       "Use the built-in Image tool exactly once to edit the attached crop. "
                       "The coordinates below describe the native crop; the supplied image may be a proportional thumbnail. "
                       "Output a square image. Preserve framing, identity, makeup, contour, hands and props. "
                       "No recrop or added border. "
                       "Return the exact PNG artifact path from the Image tool.\n" + prompt,
                       image=True, cancel=cancel)
    row = {"context": context, "recipe": recipe, "geometry": {"targets": [target], "protect": []}}
    return _return(image, generated, row, work)[0]


def one_click_preview(source, job, instruction="", authorize_ai=False, cancel=None):
    if authorize_ai is not True:
        raise WorkflowError("one_click_authorization_required", "请从这张照片的「生成预览」入口开始。")
    if not isinstance(instruction, str) or len(instruction) > 300:
        raise WorkflowError("invalid_argument", "本图要求最多 300 个字。")
    instruction = portable_text(instruction.strip())
    path, root = Path(source), Path(job)
    if (not path.is_absolute() or not root.is_absolute() or not path.is_file() or _is_link_or_reparse(path)
            or path.suffix.lower() not in (".jpg", ".jpeg", ".png") or path.stat().st_size > MAX_BYTES):
        raise WorkflowError("one_click_source", "请选择 96 MB 以内的 JPEG 或 PNG 原片。")
    with Image.open(path) as header:
        if header.width * header.height > MAX_PIXELS:
            raise WorkflowError("image_too_large", "一键试修暂支持 2400 万像素以内的照片。")
    source_hash = file_digest(path)
    original = load_image(path)
    if original.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("one_click_source", "请选择完整的不透明原片。")
    if root.exists() or _is_link_or_reparse(root) or not root.parent.is_dir():
        raise WorkflowError("destination_exists", "请选择新的试修任务目录。")
    exe = _codex()
    _cancelled(cancel)
    _require_login(exe)
    with TemporaryDirectory(prefix=".one-click-", dir=root.parent) as scratch:
        work = Path(scratch)
        _thumbnail(original, work / "analysis.png", 1240)
        limits = "，".join(f"{key} ±{value}" for key, value in TONE_LIMITS.items())
        settings = (f"只返回 JSON。tone 以 0 为中性，用小数，七项上限为 {limits}，exposure 的单位是 EV。"
                    "请给足能在修前修后看到的幅度。所有 box 都是 [左, 上, 右, 下] 的 0～1 原图比例。"
                    "crop 只允许四边各缩进至多 7%。light 为一个宽柔光区，exposure 范围 ±0.46 EV。"
                    "repair 只给一处很小且独立的真人区域，否则 null。note 只概括首版的光色和取景。")
        prompt = _guidance() + "\n" + settings + "\n本图短提示（只作审美要求）：" + json.dumps(instruction, ensure_ascii=False)
        plan = _model(exe, work, work / "analysis.png", PLAN, prompt, image=False, cancel=cancel)
        if any(phrase in instruction for phrase in ("保持原构图", "构图不变", "保留原画幅", "不裁切")):
            plan["crop"] = None
        subject, tone, frame, light, ev, target, direction = _normalise(plan, original.size)
        before = original.crop(frame)
        rendered = _tone(before, tone)
        if light and ev:
            _local_light(rendered, light, ev)
        _cancelled(cancel)
        if file_digest(path) != source_hash:
            raise WorkflowError("photo_source_changed", "生成期间原片发生变化，请重新开始。")
    root.mkdir()
    preview = root / "preview.png"
    changed = frame != [0, 0, *original.size]
    save_new_png(before, root / "before.png")
    if changed:
        save_new_png(original, root / "original.png")
    save_new_png(rendered, preview)
    w, h = before.size
    comparison = {"changed_frame": changed, "geometry": {"crop": frame,
                  "review": light or target or [w // 4, h // 4, w - w // 4, h - h // 4]}}
    pages, hashes, errors = _comparisons(root, comparison, preview, fit=True)
    note = str(plan.get("note", ""))[:160]
    result = {"job": str(root), "preview": str(preview), "sha256": file_digest(preview),
              "source_sha256": source_hash, "subject": subject, "image_status": "pending" if target else "skipped",
              "dimensions": list(before.size), "note": note,
              "comparisons": pages, "comparison_sha256": hashes, "comparison_errors": errors,
              "tone": tone, "crop": frame, "local_light": light, "local_exposure": ev}
    receipt = {"result": result, "comparison": comparison,
               "repair": {"box": target, "direction": direction} if target else None}
    atomic_json(root / "one-click.json", receipt)
    try:
        if not _is_link_or_reparse(root.parent / LATEST):
            atomic_json(root.parent / LATEST, {"job": root.name})
    except OSError:
        pass  # The current verified preview is still usable without a recent-entry index.
    return result


def _read_json(path):
    if _is_link_or_reparse(path) or path.stat().st_size > 16_000:
        raise ValueError("Invalid preview receipt")
    value = json.loads(path.read_text("utf-8"))
    if not isinstance(value, dict):
        raise ValueError("Invalid preview receipt")
    return value


def _verify_preview(root, result, filename):
    path = root / filename
    if (_is_link_or_reparse(root) or _is_link_or_reparse(path)
            or Path(result["preview"]).resolve() != path.resolve()
            or not re.fullmatch(r"[a-f0-9]{64}", result["sha256"])
            or file_digest(path) != result["sha256"]):
        raise ValueError("Preview changed")
    return path


def one_click_refine(job, expected_sha256, authorize_ai=False, cancel=None):
    if authorize_ai is not True:
        raise WorkflowError("one_click_authorization_required", "请在启动这张照片的一键试修时授权。")
    root = Path(job)
    if not root.is_absolute():
        raise WorkflowError("one_click_no_result", "找不到原试修结果。")
    try:
        record = _read_json(root / "one-click.json")
        base, repair = record["result"], record["repair"]
        source = _verify_preview(root, base, "preview.png")
        if base["sha256"] != expected_sha256 or base["subject"] != "portrait" or not isinstance(repair, dict):
            raise ValueError("No authorized repair target")
        bounds = repair["box"]
        w, h = base["dimensions"]
        if (not isinstance(bounds, list) or len(bounds) != 4 or any(type(n) is not int for n in bounds)
                or not _in_frame(bounds, (0, 0, w, h))
                or (bounds[2] - bounds[0]) * (bounds[3] - bounds[1]) > w * h * .025 * (1 / .86**2)):
            raise ValueError("Invalid repair target")
        direction = portable_text(repair["direction"])
        with project_lock(root):
            done = root / "one-click-refined.json"
            if done.is_file():
                prior = _read_json(done)
                _verify_preview(root, prior, "preview-local.png")
                return prior
            preview = root / "preview-local.png"
            image = load_image(source)
            with TemporaryDirectory(prefix=".repair-", dir=root) as scratch:
                repaired = _image_repair(_codex(), Path(scratch), image, bounds, direction, cancel)
            _cancelled(cancel)
            _verify_preview(root, base, "preview.png")
            if ImageChops.difference(repaired.crop(bounds).convert("RGB"), image.crop(bounds).convert("RGB")).getbbox() is None:
                raise WorkflowError("one_click_repair_unchanged", "局部候选没有有效变化。")
            save_new_png(repaired, preview)
            pages, hashes, errors = _comparisons(root, record["comparison"], preview, fit=True)
            result = {**base, "preview": str(preview), "sha256": file_digest(preview), "image_status": "used",
                      "note": "已通过对位检查并生成局部候选。", "comparisons": pages,
                      "comparison_sha256": hashes, "comparison_errors": errors}
            atomic_json(done, result)
            return result
    except (WorkflowError, OSError, ValueError, KeyError, TypeError) as exc:
        _cancelled(cancel)
        return {"job": str(root), "image_status": "fallback",
                "image_failure": exc.code if isinstance(exc, WorkflowError) else "image_candidate_invalid"}


def one_click_recent(project_root):
    parent = Path(project_root)
    try:
        name = _read_json(parent / LATEST)["job"]
        if not parent.is_absolute() or not isinstance(name, str) or Path(name).name != name or name in (".", ".."):
            raise ValueError("Invalid recent preview")
        root = parent / name
        row = _read_json(root / "one-click.json")
        result = row.get("result", row)
        _verify_preview(root, result, "preview.png")
        return {**result, "image_status": "skipped" if result.get("image_status") == "pending" else result["image_status"]}
    except (OSError, ValueError, TypeError, KeyError) as exc:
        raise WorkflowError("one_click_no_result", "当前项目目录还没有可打开的试修预览。") from exc


def one_click_export(job, expected_sha256, destination):
    root, target = Path(job), Path(destination)
    if (not root.is_absolute() or not target.is_absolute() or target.suffix.lower() != ".png"
            or not target.parent.is_dir()):
        raise WorkflowError("invalid_destination", "请选择已有文件夹下的新 PNG 路径。")
    try:
        receipt = _read_json(root / "one-click.json")
        record = receipt.get("result", receipt)
        selected = "preview.png"
        if record["sha256"] != expected_sha256:
            record = _read_json(root / "one-click-refined.json")
            selected = "preview-local.png"
        if record["sha256"] != expected_sha256 or target.resolve().is_relative_to(root.resolve()):
            raise ValueError("Invalid preview or destination")
        publish_verified_copy(_verify_preview(root, record, selected), target, expected_sha256)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        raise WorkflowError("one_click_export_failed", "预览已变化，或保存位置已有同名文件。") from exc
    return {"destination": str(target), "sha256": expected_sha256}
