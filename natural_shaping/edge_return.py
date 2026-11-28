"""Prepare and export a feathered edge return on a saved 8-bit canvas."""

import math
from pathlib import Path
from statistics import median
import tempfile
from time import perf_counter

from PIL import Image, ImageChops, ImageFilter, ImageStat

from .errors import WorkflowError
from .images import load_image, match_profile, number
from .storage import _publish_asset_no_replace


OP = "edge_return_export"


def _integer(value, name, minimum, maximum):
    v = number(value, name, minimum, maximum)
    if not v.is_integer():
        raise WorkflowError("invalid_argument", name + " must be an integer.")
    return int(v)


def _smooth(value):
    t = max(0.0, min(1.0, value))
    return t * t * (3 - 2 * t)


def _edge_map(im):
    return im.convert("L").filter(ImageFilter.GaussianBlur(0.7)).filter(ImageFilter.FIND_EDGES)


def _align(master, donor, context, start):
    """Bounded integer translation after normalizing the candidate's aspect ratio."""
    ox, oy, width, height = context
    aspect_error = abs((donor.width * height) / (donor.height * width) - 1)
    if aspect_error > .018:
        raise WorkflowError("edge_return_aspect", "候选画幅与参考画布不符。请用同构图、同画幅比例重新生成。")
    if donor.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("edge_return_donor_alpha", "候选必须覆盖完整参考画布，不能含透明缺口。")
    normalized = donor.resize((width, height), Image.Resampling.LANCZOS)
    fixed = _edge_map(master.crop((ox, oy, min(start, ox + width), min(master.height, oy + height))))
    moving = _edge_map(normalized)
    opacity = master.getchannel("A")
    radius = max(3, min(12, round(min(width, height) * .009)))
    margin, side = radius + 4, min(96, max(32, fixed.width // 5))
    tiles = []
    if fixed.width > side + 2 * margin and fixed.height > side + 2 * margin:
        positions = lambda length, count: sorted({round(margin + i * (length - side - 2 * margin) / (count - 1)) for i in range(count)})
        for y in positions(fixed.height, 6):
            for x in positions(fixed.width, 5):
                box = (x, y, x + side, y + side)
                if opacity.crop((x + ox, y + oy, x + ox + side, y + oy + side)).getextrema() != (255, 255):
                    continue
                patch = fixed.crop(box)
                texture = ImageStat.Stat(patch).stddev[0]
                if texture >= 3.5:
                    tiles.append((texture, x, y, patch))
    selected = sorted(tiles, reverse=True, key=lambda item: item[0])[:12]
    if len(selected) < 4:
        raise WorkflowError("edge_return_alignment", "参考区可识别的纹理太少，无法安全自动对齐。")

    def score(patch, x, y):
        other = moving.crop((x, y, x + side, y + side))
        return ImageStat.Stat(ImageChops.difference(patch, other)).mean[0]

    votes = []
    for texture, x, y, patch in selected:
        best = min((score(patch, x + dx, y + dy), dx, dy)
                   for dy in range(-radius, radius + 1) for dx in range(-radius, radius + 1))
        if best[0] <= max(2.8, texture * .60):
            votes.append(best)
    if len(votes) >= 4:
        dx = round(median(vote[1] for vote in votes))
        dy = round(median(vote[2] for vote in votes))
        inliers = sum(abs(vote[1] - dx) <= 2 and abs(vote[2] - dy) <= 2 for vote in votes)
        if inliers >= max(4, math.ceil(len(selected) * .67)) and max(abs(dx), abs(dy)) < radius:
            return normalized, (dx, dy), dict(inliers=inliers, tiles=len(selected), sample_delta=[dx, dy])
    raise WorkflowError("edge_return_alignment", "候选与母版的保留区对齐不一致，已停止回贴。")


def _sample(im, size, context, box, delta, start, inset):
    ox, oy, _, _ = context
    left, top, right, bottom = box
    dx, dy = delta
    # Pad only by the measured registration shift. This handles small coordinate offsets at the
    # normalized guide boundary without changing the requested canvas or moving original pixels.
    pad = max(abs(dx), abs(dy))
    if pad:
        w, h = im.size
        extended = Image.new("RGBA", (w + 2 * pad, h + 2 * pad))
        extended.paste(im, (pad, pad))
        extended.paste(im.crop((0, 0, 1, h)).resize((pad, h)), (0, pad))
        extended.paste(im.crop((w - 1, 0, w, h)).resize((pad, h)), (w + pad, pad))
        extended.paste(extended.crop((0, pad, w + 2 * pad, pad + 1)).resize((w + 2 * pad, pad)), (0, 0))
        extended.paste(extended.crop((0, h + pad - 1, w + 2 * pad, h + pad)).resize((w + 2 * pad, pad)), (0, h + pad))
        im = extended
    x0, y0 = left - ox + dx + pad, top - oy + dy + pad
    x1, y1 = right - ox + dx + pad, bottom - oy + dy + pad
    if x0 < 0 or y0 < 0 or x1 + inset > im.width or y1 > im.height:
        raise WorkflowError("edge_return_coverage", "候选参考画布未覆盖全部回贴范围。")
    if not inset:
        return im.crop((x0, y0, x1, y1))

    def ix(x):
        return x - ox + dx + pad + inset * max(0, (x - start) / (size[0] - start)) ** 2
    mesh = []
    for a in range(left, right, 8):
        b = min(a + 8, right)
        mesh.append(((a - left, 0, b - left, bottom - top),
                     (ix(a), y0, ix(a), y1, ix(b), y1, ix(b), y0)))
    return im.transform((right - left, bottom - top), Image.Transform.MESH, mesh, Image.Resampling.BICUBIC)


def _match_tone(master, donor, context, offset, start, top, bottom, feather):
    x = max(context[0], start - max(70, feather * 3))
    last = start - 4
    if last <= x:
        raise WorkflowError("edge_return_coverage", "候选需要包含接缝左侧的原图上下文。")
    box = (x, top, last, bottom)
    overlap = _sample(donor, master.size, context, box, offset, start, 0)
    source = master.crop(box)
    if source.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("edge_return_coverage", "接缝左侧参考区有透明缺口。")
    size = (min(32, source.width), min(220, source.height))
    left = source.convert("RGB").resize(size, Image.Resampling.BOX)
    right = overlap.convert("RGB").resize(size, Image.Resampling.BOX)
    return tuple(round(max(-26, min(26, ImageStat.Stat(ImageChops.subtract(a, b, offset=128)).median[0] - 128)))
                 for a, b in zip(left.split(), right.split()))


def _mask(box, start, feather, vertical_feather):
    left, top, right, bottom = box
    horizontal = [_smooth((x - left) / feather) if feather else 1 for x in range(left, right)]
    steps = []
    for y in range(top, bottom):
        weight = _smooth(min(y - top, bottom - 1 - y) / vertical_feather) if vertical_feather else 1
        steps.append(bytes(round(255 * value * weight) for value in horizontal))
    return Image.frombytes("L", (right - left, bottom - top), b"".join(steps))


def prepare_edge_return(base, candidate, preset, *, recover_framing=False, seam_shift=0):
    """Return the masked layer, its canvas origin, and a record of the alignment."""
    started = perf_counter()
    master = load_image(base)
    donor, profile = match_profile(load_image(candidate), master)
    width, height = master.size
    if width * height > 24_000_000 or donor.width * donor.height > 24_000_000:
        raise WorkflowError("image_too_large", "边缘回贴支持不超过 2400 万像素的单图。")
    if not isinstance(preset, dict) or set(preset) - {"edge_width", "feather", "context", "vertical", "vertical_feather", "inset"}:
        raise WorkflowError("invalid_argument", "调整预设格式无效。")
    edge_width = _integer(preset.get("edge_width"), "edge_width", 1, width // 2)
    start = width - edge_width
    feather = _integer(preset.get("feather", 32), "feather", 0, min(256, start - 1))
    inset = _integer(preset.get("inset", 0), "inset", 0, min(256, edge_width // 2))
    context = preset.get("context") or [0, 0, width, height]
    limits = ((0, start - feather), (0, height - 1), (1, width + 512), (1, height + 512))
    if not isinstance(context, list) or len(context) != 4:
        raise WorkflowError("invalid_argument", "context needs x, y, width, height.")
    context = tuple(_integer(v, "context", *limit) for v, limit in zip(context, limits))
    vertical = preset.get("vertical") or [0, height]
    if not isinstance(vertical, list) or len(vertical) != 2:
        raise WorkflowError("invalid_argument", "vertical needs two rows.")
    top = _integer(vertical[0], "top", context[1], height - 1)
    bottom = _integer(vertical[1], "bottom", top + 1, min(height, context[1] + context[3]))
    vertical_feather = _integer(preset.get("vertical_feather", 0), "vertical_feather", 0, min(256, (bottom - top) // 2))
    if context[0] + context[2] < width + inset:
        raise WorkflowError("edge_return_coverage", "候选参考画布未覆盖全部回贴范围。")
    if context[2] * context[3] > 24_000_000:
        raise WorkflowError("image_too_large", "参考画布超过边缘回贴的像素限制。")
    box = (start - feather, top, width, bottom)
    try:
        donor, offset, alignment = _align(master, donor, context, start)
    except WorkflowError as exc:
        if not recover_framing or exc.code not in ("edge_return_alignment", "edge_return_aspect"):
            raise
        from .edge_registration import recover_canvas
        recovered = recover_canvas(master, donor, context, start,
                                   (box[0], top, width + inset, bottom))
        donor, offset, alignment = recovered.image, (0, 0), recovered.evidence
    aligned = perf_counter()
    returned = _sample(donor, master.size, context, box, offset, start, inset)
    tone = _match_tone(master, donor, context, offset, start, top, bottom, feather)
    adjusted = [band.point([min(255, max(0, i + d)) for i in range(256)])
                for band, d in zip(returned.convert("RGB").split(), tone)]
    layer = Image.merge("RGBA", (*adjusted, _mask(box, start, feather, vertical_feather)))
    seam = None
    if seam_shift:
        from .edge_registration import calibrate_seam
        layer, seam = calibrate_seam(master, layer, box[:2], start, seam_shift)
    prepared = perf_counter()
    return master, layer, box[:2], {
        "alignment": alignment, "tone_delta": tone, "affected_rect": box, "profile": profile, "seam": seam,
        "seconds": {"load_and_align": aligned - started, "mask_and_tone": prepared - aligned},
    }


def edge_return_export(base, candidate, destination, preset):
    path = png_destination(destination)
    master, layer, origin, result = prepare_edge_return(base, candidate, preset)
    started = perf_counter()
    master.alpha_composite(layer, dest=origin)
    if master.getchannel("A").getextrema() != (255, 255):
        raise WorkflowError("edge_return_coverage", "回贴后画布仍有透明空洞，未导出。请核对画幅、边缘宽度和范围。")
    rendered = perf_counter()
    save_new_png(master.convert("RGB"), path)
    result["seconds"].update(composite=rendered - started, export=perf_counter() - rendered)
    return {**result, "destination": str(path.resolve()), "dimensions": master.size}


def png_destination(destination):
    path = Path(destination)
    if path.suffix.lower() != ".png" or not path.parent.is_dir():
        raise WorkflowError("invalid_destination", "请选择已存在的目录和一个新的 PNG 文件名。")
    if path.exists() or path.is_symlink():
        raise WorkflowError("destination_exists", "请选择一个新的 PNG 文件名。")
    return path


def save_new_png(image, path):
    with tempfile.NamedTemporaryFile(prefix=".edge-return-", suffix=".tmp", dir=path.parent, delete=False) as tmp:
        temp = Path(tmp.name)
        try:
            image.save(tmp, format="PNG", compress_level=4, icc_profile=image.info.get("icc_profile"))
            tmp.close()
            _publish_asset_no_replace(temp, path)
        except FileExistsError:
            raise WorkflowError("destination_exists", "请选择一个新的 PNG 文件名。") from None
        finally:
            tmp.close()
            temp.unlink(missing_ok=True)
